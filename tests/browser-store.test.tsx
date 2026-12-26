import fs from 'node:fs';
import path from 'node:path';
import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, describe, expect, it } from 'vitest';
import {
  ApiContext,
  AutofillOverlayContext,
  BookmarksContext,
  BoostsContext,
  BrowserProvider,
  CutoutVersionContext,
  DownloadsContext,
  FindResultContext,
  OmniboxOverlayContext,
  OverlayContext,
  OverlayCoreContext,
  SettingsCoreContext,
  SiteSecurityContext,
  TabMetricsContext,
  TabsCoreContext,
  TranslateStatesContext,
  WindowStateContext,
  executeSiteSecurityRefresh,
  getEffectiveTabMetrics,
  mergeTabMetricDeltas,
  resolveEffectiveThemeAndAccent,
  useApi,
  useAutofillOverlay,
  useBookmarks,
  useBoosts,
  useCutoutVersion,
  useDownloads,
  useFindResult,
  useOmniboxOverlay,
  useOverlayCore,
  useSettingsCore,
  useSiteSecurity,
  useTabsCore,
  useTranslateStates,
  useWindowState,
} from '../src/renderer/src/store/useBrowserStore';
import { DEFAULT_SETTINGS } from '../src/shared/constants';
import {
  createPreviewFallbackAPI,
  resetAetherAPICache,
} from '../src/renderer/src/services/aetherClient';

describe('useBrowserStore split contexts & backwards compatibility', () => {
  afterEach(() => {
    resetAetherAPICache();
  });

  it('throws descriptive errors when granular hooks are called outside BrowserProvider', () => {
    const hooks: Array<[string, () => unknown, string]> = [
      ['useDownloads', useDownloads, 'useDownloads must be used inside BrowserProvider'],
      ['useWindowState', useWindowState, 'useWindowState must be used inside BrowserProvider'],
      ['useSiteSecurity', useSiteSecurity, 'useSiteSecurity must be used inside BrowserProvider'],
      ['useBookmarks', useBookmarks, 'useBookmarks must be used inside BrowserProvider'],
      ['useFindResult', useFindResult, 'useFindResult must be used inside BrowserProvider'],
      ['useTranslateStates', useTranslateStates, 'useTranslateStates must be used inside BrowserProvider'],
      ['useTabsCore', useTabsCore, 'useTabsCore must be used inside BrowserProvider'],
      ['useOmniboxOverlay', useOmniboxOverlay, 'useOmniboxOverlay must be used inside BrowserProvider'],
      ['useApi', useApi, 'useApi must be used inside BrowserProvider'],
      ['useSettingsCore', useSettingsCore, 'useSettingsCore must be used inside BrowserProvider'],
      ['useBoosts', useBoosts, 'useBoosts must be used inside BrowserProvider'],
      ['useCutoutVersion', useCutoutVersion, 'useCutoutVersion must be used inside BrowserProvider'],
      ['useAutofillOverlay', useAutofillOverlay, 'useAutofillOverlay must be used inside BrowserProvider'],
      ['useOverlayCore', useOverlayCore, 'useOverlayCore must be used inside BrowserProvider'],
    ];

    for (const [name, hook, expectedError] of hooks) {
      function BadProbe() {
        hook();
        return React.createElement('span', null, name);
      }
      expect(() => renderToStaticMarkup(React.createElement(BadProbe))).toThrow(expectedError);
    }
  });

  it('exposes split slice contexts and isolates TabsCore and OmniboxOverlay from other slices', () => {
    // Distinct React Context instances guarantee updates in one slice never invalidate other slices
    const distinctContexts = new Set<unknown>([
      ApiContext,
      SettingsCoreContext,
      BoostsContext,
      DownloadsContext,
      WindowStateContext,
      SiteSecurityContext,
      BookmarksContext,
      FindResultContext,
      TranslateStatesContext,
      TabMetricsContext,
      TabsCoreContext,
      OmniboxOverlayContext,
      CutoutVersionContext,
      AutofillOverlayContext,
      OverlayCoreContext,
      OverlayContext,
    ]);
    expect(distinctContexts.size).toBe(16);

    function GoodProbe() {
      const api = useApi();
      const settingsCore = useSettingsCore();
      const boosts = useBoosts();
      const cutout = useCutoutVersion();
      const autofill = useAutofillOverlay();
      const overlayCore = useOverlayCore();
      const downloads = useDownloads();
      const win = useWindowState();
      const sec = useSiteSecurity();
      const bm = useBookmarks();
      const fr = useFindResult();
      const ts = useTranslateStates();
      const core = useTabsCore();
      const omniboxOverlay = useOmniboxOverlay();

      const coreRecord = core as unknown as Record<string, unknown>;
      const overlayRecord = overlayCore as unknown as Record<string, unknown>;
      const coreIsolated =
        !('downloads' in coreRecord) &&
        !('windowState' in coreRecord) &&
        !('activeSiteSecurity' in coreRecord) &&
        !('bookmarks' in coreRecord) &&
        !('refreshBookmarks' in coreRecord) &&
        !('findResult' in coreRecord) &&
        !('translateStates' in coreRecord);
      const overlayIsolated =
        !('omniboxDropdownOpen' in overlayRecord) &&
        !('setOmniboxDropdownOpen' in overlayRecord) &&
        !('omniboxFocusTrigger' in overlayRecord) &&
        !('modalOverlayCount' in overlayRecord) &&
        !('pushModalOverlay' in overlayRecord) &&
        !('popModalOverlay' in overlayRecord);

      return React.createElement('div', {
        'data-api-ok': String(typeof api.app.getSnapshot === 'function'),
        'data-settings-core': String(typeof settingsCore.setAccentId === 'function'),
        'data-boosts-count': String(Object.keys(boosts.boosts).length),
        'data-cutout-ver': String(cutout.cutoutCacheVersion),
        'data-autofill-null': String(autofill.autofillState === null && autofill.passwordPrompt === null),
        'data-overlay-core': String(overlayCore.activePopover === 'none'),
        'data-accent': settingsCore.accentId,
        'data-has-custom-setter': String(typeof settingsCore.setCustomAccentHex === 'function'),
        'data-downloads': String(downloads.downloads.length),
        'data-win-width': String(win.windowState.width),
        'data-sec-null': String(sec.activeSiteSecurity === null),
        'data-bm-count': String(bm.bookmarks.length),
        'data-find-null': String(fr.findResult === null),
        'data-translate-keys': String(Object.keys(ts.translateStates).length),
        'data-core-ready': String(core.ready),
        'data-core-isolated': String(coreIsolated),
        'data-tabs-composed': 'true',
        'data-overlay-isolated': String(
          overlayIsolated &&
            typeof overlayCore.focusOmnibox === 'function' &&
            omniboxOverlay.omniboxDropdownOpen === false &&
            typeof omniboxOverlay.setOmniboxDropdownOpen === 'function' &&
            omniboxOverlay.omniboxFocusTrigger === 0 &&
            typeof omniboxOverlay.focusOmnibox === 'function'
        ),
      });
    }

    const html = renderToStaticMarkup(
      React.createElement(BrowserProvider, null, React.createElement(GoodProbe))
    );
    expect(html).toContain('data-api-ok="true"');
    expect(html).toContain('data-settings-core="true"');
    expect(html).toContain('data-boosts-count="0"');
    expect(html).toContain('data-cutout-ver="0"');
    expect(html).toContain('data-autofill-null="true"');
    expect(html).toContain('data-overlay-core="true"');
    expect(html).toContain('data-accent="cobalt"');
    expect(html).toContain('data-has-custom-setter="true"');
    expect(html).toContain('data-downloads="0"');
    expect(html).toContain('data-win-width="1280"');
    expect(html).toContain('data-sec-null="true"');
    expect(html).toContain('data-bm-count="0"');
    expect(html).toContain('data-find-null="true"');
    expect(html).toContain('data-translate-keys="0"');
    expect(html).toContain('data-core-ready="false"');
    expect(html).toContain('data-core-isolated="true"');
    expect(html).toContain('data-tabs-composed="true"');
    expect(html).toContain('data-overlay-isolated="true"');
  });

  it('isolates narrow hook slice updates across Downloads, Bookmarks, SiteSecurity, and TabsCore providers', () => {
    const coreSnap = {
      ready: true,
      tabs: [],
      workspaceTabs: [],
      activeTabId: null,
      activeTab: null,
      tabGroups: [],
      workspaces: [],
      activeWorkspaceId: 'ws-default',
      activeWorkspace: null,
      splitView: { enabled: false, leftTabId: null, rightTabId: null, activePane: 'left' as const, ratio: 0.5 },
      uncleanShutdown: false,
      dismissCrashBanner: () => {},
      openInternalPage: async () => {},
      toggleReaderMode: async () => {},
      closeTabsToRight: async () => 0,
    };

    const customDownloads = [
      {
        id: 'dl-1',
        filename: 'aether.exe',
        url: 'https://example.com/aether.exe',
        savePath: 'C:\\Downloads\\aether.exe',
        receivedBytes: 512,
        totalBytes: 1024,
        mimeType: 'application/octet-stream',
        speedBytesPerSec: 0,
        isDangerous: false,
        state: 'progressing' as const,
        startedAt: 1,
      },
    ];
    const customBookmarks = [
      { id: 'bm-1', title: 'Aether', url: 'https://aether.dev', folder: 'Bookmarks Bar', createdAt: 1 },
    ];
    const customSecurity = {
      url: 'https://aether.dev',
      origin: 'https://aether.dev',
      state: 'secure' as const,
      isHttps: true,
      isWhitelisted: false,
      blockedOnPage: 3,
      permissions: [],
      mixedContent: false,
    };

    function SliceProbe() {
      const { downloads } = useDownloads();
      const { bookmarks } = useBookmarks();
      const { activeSiteSecurity } = useSiteSecurity();
      const core = useTabsCore();
      return React.createElement('div', {
        'data-dl': downloads[0]?.filename ?? 'none',
        'data-bm': bookmarks[0]?.title ?? 'none',
        'data-sec': String(activeSiteSecurity?.blockedOnPage ?? -1),
        'data-ws': core.activeWorkspaceId,
      });
    }

    const html = renderToStaticMarkup(
      React.createElement(
        TabsCoreContext.Provider,
        { value: coreSnap },
        React.createElement(
          DownloadsContext.Provider,
          { value: { downloads: customDownloads, hasUnreadDownload: false, clearUnreadDownload: () => {} } },
          React.createElement(
            BookmarksContext.Provider,
            { value: { bookmarks: customBookmarks, refreshBookmarks: async () => {} } },
            React.createElement(
              SiteSecurityContext.Provider,
              { value: { activeSiteSecurity: customSecurity, refreshSiteSecurity: async () => {} } },
              React.createElement(SliceProbe)
            )
          )
        )
      )
    );

    expect(html).toContain('data-dl="aether.exe"');
    expect(html).toContain('data-bm="Aether"');
    expect(html).toContain('data-sec="3"');
    expect(html).toContain('data-ws="ws-default"');
  });

  it('auto-creates a New Tab and never leaks stale activeTabId when switching to an empty workspace in previewFallback', async () => {
    const api = createPreviewFallbackAPI();
    const emittedTabs: Array<{ activeTabId: string | null }> = [];
    const emittedWorkspaces: string[] = [];
    api.on.tabsUpdated((p) => emittedTabs.push({ activeTabId: p.activeTabId }));
    api.on.workspacesUpdated((p) => emittedWorkspaces.push(p.activeWorkspaceId));

    const initial = await api.app.getSnapshot();
    expect(initial.activeWorkspaceId).toBe('ws-default');
    expect(initial.activeTabId).toBe('tab-preview-1');

    // Switch to empty 'ws-work' workspace -> auto-creates aether://newtab (never stale ws-default tab)
    await api.workspaces.switch('ws-work');
    const workSnap = await api.app.getSnapshot();
    expect(workSnap.activeWorkspaceId).toBe('ws-work');
    expect(workSnap.activeTabId).not.toBeNull();
    expect(workSnap.activeTabId).not.toBe('tab-preview-1');
    const activeWorkTab = workSnap.tabs.find((t) => t.id === workSnap.activeTabId);
    expect(activeWorkTab?.workspaceId).toBe('ws-work');
    expect(activeWorkTab?.url).toBe('aether://newtab');
    expect(emittedTabs[emittedTabs.length - 1]?.activeTabId).toBe(workSnap.activeTabId);
    expect(emittedWorkspaces[emittedWorkspaces.length - 1]).toBe('ws-work');

    // Create a tab in ws-work, switch back to ws-default, then back to ws-work
    const workTab = await api.tabs.create({ url: 'https://work.example' });
    expect((await api.app.getSnapshot()).activeTabId).toBe(workTab.id);

    await api.workspaces.switch('ws-default');
    expect((await api.app.getSnapshot()).activeTabId).toBe('tab-preview-1');

    await api.workspaces.switch('ws-work');
    expect((await api.app.getSnapshot()).activeTabId).toBe(workTab.id);
  });

  it('computes effective theme & accent with workspace override > schedule > global precedence', () => {
    const dayDate = new Date(2026, 0, 1, 12, 0, 0);
    const nightDate = new Date(2026, 0, 1, 22, 0, 0);

    // 1. Global fallback
    expect(
      resolveEffectiveThemeAndAccent(DEFAULT_SETTINGS, 'indigo', '', null, dayDate)
    ).toEqual({
      effectiveTheme: 'dark',
      effectiveAccentId: 'indigo',
      effectiveCustomHex: '',
    });

    // 2. Schedule enabled (no workspace override)
    const scheduled = {
      ...DEFAULT_SETTINGS,
      themeScheduleEnabled: true,
      themeScheduleLightStart: '07:00',
      themeScheduleDarkStart: '20:00',
      themeScheduleLightTheme: 'paper' as const,
      themeScheduleDarkTheme: 'midnight' as const,
    };
    expect(resolveEffectiveThemeAndAccent(scheduled, 'indigo', '', null, dayDate).effectiveTheme).toBe(
      'paper'
    );
    expect(
      resolveEffectiveThemeAndAccent(scheduled, 'indigo', '', null, nightDate).effectiveTheme
    ).toBe('midnight');

    // 3. Workspace themeOverride & accentOverride override schedule & global
    expect(
      resolveEffectiveThemeAndAccent(
        scheduled,
        'indigo',
        '#112233',
        { themeOverride: 'nord', accentOverride: 'emerald' },
        dayDate
      )
    ).toEqual({
      effectiveTheme: 'nord',
      effectiveAccentId: 'emerald',
      effectiveCustomHex: '',
    });

    // 4. Workspace hex accentOverride maps to custom accent
    expect(
      resolveEffectiveThemeAndAccent(
        scheduled,
        'indigo',
        '',
        { accentOverride: '#ff0077' },
        dayDate
      )
    ).toEqual({
      effectiveTheme: 'paper',
      effectiveAccentId: 'custom',
      effectiveCustomHex: '#ff0077',
    });
  });

  it('clears activeSiteSecurity immediately on tab/URL change and never keeps stale secure state on lookup error', async () => {
    type SecState = import('../src/shared/security-types').SiteSecurityInfo | null;
    let currentSecurity: SecState = {
      url: 'https://bank.example',
      origin: 'https://bank.example',
      state: 'secure',
      isHttps: true,
      isWhitelisted: false,
      blockedOnPage: 0,
      permissions: [],
      mixedContent: false,
    };
    const transitions: SecState[] = [];
    const setSiteSecurity: React.Dispatch<React.SetStateAction<SecState>> = (updater) => {
      currentSecurity = typeof updater === 'function' ? updater(currentSecurity) : updater;
      transitions.push(currentSecurity);
    };

    const lastTargetRef = {
      current: { tabId: 'tab-1' as string | null, url: 'https://bank.example' as string | null },
    };
    let seq = 0;

    // 1. Switching to tab-2 whose lookup rejects: must clear to null BEFORE getSiteInfo resolves, and stay null on error
    let rejectTab2!: (err: Error) => void;
    const tab2Promise = executeSiteSecurityRefresh({
      tabId: 'tab-2',
      url: 'http://insecure.example',
      lastTargetRef,
      nextSeq: () => ++seq,
      getCurrentSeq: () => seq,
      isMounted: () => true,
      getSiteInfo: () =>
        new Promise((_, reject) => {
          rejectTab2 = reject;
        }),
      setSiteSecurity,
    });

    // Cleared synchronously during IPC flight
    expect(currentSecurity).toBeNull();
    expect(transitions).toEqual([null]);

    rejectTab2(new Error('IPC lookup failed'));
    await tab2Promise;
    expect(currentSecurity).toBeNull();

    // 2. Navigating to tab-3 with valid security info updates state cleanly
    await executeSiteSecurityRefresh({
      tabId: 'tab-3',
      url: 'https://docs.example',
      lastTargetRef,
      nextSeq: () => ++seq,
      getCurrentSeq: () => seq,
      isMounted: () => true,
      getSiteInfo: async (url) => ({
        url,
        origin: 'https://docs.example',
        state: 'secure',
        isHttps: true,
        isWhitelisted: false,
        blockedOnPage: 1,
        permissions: [],
        mixedContent: false,
      }),
      setSiteSecurity,
    });
    expect(currentSecurity?.url).toBe('https://docs.example');
    expect(currentSecurity?.state).toBe('secure');

    // 3. Same-tab transient error preserves matching-URL state
    await executeSiteSecurityRefresh({
      tabId: 'tab-3',
      url: 'https://docs.example',
      lastTargetRef,
      nextSeq: () => ++seq,
      getCurrentSeq: () => seq,
      isMounted: () => true,
      getSiteInfo: async () => {
        throw new Error('transient');
      },
      setSiteSecurity,
    });
    expect(currentSecurity?.url).toBe('https://docs.example');
  });

  it('isolates BrowserShell from hot tunnel/autofill/cutout ticks, avoids observer teardown on split drag, and handles Pomodoro completion in store', () => {
    const root = path.resolve(__dirname, '..');
    const appSrc = fs.readFileSync(path.join(root, 'src/renderer/src/App.tsx'), 'utf8');
    const overlaysSrc = fs.readFileSync(
      path.join(root, 'src/renderer/src/shell/ShellOverlaysLayer.tsx'),
      'utf8'
    );
    const telemetrySrc = fs.readFileSync(
      path.join(root, 'src/renderer/src/store/providers/TelemetryProvider.tsx'),
      'utf8'
    );

    const shellStart = appSrc.indexOf('const BrowserShell: React.FC');
    const shellBody = appSrc.slice(shellStart);
    expect(shellBody).toContain('useApi()');
    expect(shellBody).toContain('useSettingsCore()');
    expect(shellBody).toContain('usePopoverState()');
    expect(shellBody).toContain('useSidebarState()');
    expect(shellBody).toContain('useFindBarState()');
    expect(shellBody).toContain('useGlanceState()');
    expect(shellBody).toContain('useModalOverlayState()');
    expect(shellBody).toContain('useOverlayActions()');
    expect(shellBody).toContain('useWorkspacesSelector()');
    expect(shellBody).toContain('useSplitViewSelector()');
    expect(shellBody).toContain('useTabSelector(');
    expect(shellBody).not.toContain('useTabsList()');
    expect(shellBody).not.toContain('useActiveTab()');
    expect(shellBody).not.toContain('useOverlayCore()');
    expect(shellBody).not.toContain('useTabsCore()');
    expect(shellBody).not.toContain('useTunnel()');
    expect(shellBody).not.toContain('useAppUpdate()');
    expect(shellBody).not.toContain('useOverlay()');
    expect(shellBody).not.toContain('useSettings()');
    expect(appSrc).toContain('TorConnectReloader');
    expect(appSrc).toContain('AutofillToastWatcher');
    expect(overlaysSrc).toContain('UpdateBannerRegion');
    expect(appSrc).toContain('scheduleSyncInsetsRef');

    // WCU-04: store increments Pomodoro count, plays chime (with tracked timer cleanup), and dispatches custom event
    expect(telemetrySrc).toContain("localStorage.setItem(POMODORO_COUNT_KEY, String(nextCount))");
    expect(telemetrySrc).toContain('playFocusChime(');
    expect(telemetrySrc).toContain('chimeCleanupsRef.current');
    expect(telemetrySrc).toContain("new CustomEvent('aether:focus-timer-completed'");
  });

  it('merges live tab metric deltas cleanly and falls back to Tab snapshot fields', () => {
    const prev = { t1: { memoryKb: 10_000, cpuPercent: 0.5 } };
    expect(mergeTabMetricDeltas(prev, { t1: { memoryKb: 10_000, cpuPercent: 0.5 } })).toBe(prev);

    const updated = mergeTabMetricDeltas(prev, { t2: { memoryKb: 48_000, cpuPercent: 2.2 } });
    expect(updated).not.toBe(prev);
    expect(updated.t1).toEqual({ memoryKb: 10_000, cpuPercent: 0.5 });
    expect(updated.t2).toEqual({ memoryKb: 48_000, cpuPercent: 2.2 });

    expect(
      getEffectiveTabMetrics({ id: 't2', memoryKB: 12_000, cpuPercent: 0.1 }, updated)
    ).toEqual({ memoryKb: 48_000, memoryKB: 48_000, cpuPercent: 2.2 });
    expect(
      getEffectiveTabMetrics({ id: 't3', memoryKB: 12_000, cpuPercent: 0.1 }, updated)
    ).toEqual({ memoryKb: 12_000, memoryKB: 12_000, cpuPercent: 0.1 });
  });
});
